use serde_json::{Value, json};

use super::{
    START_DEFAULT_TIMEOUT_SECS, WAIT_DEFAULT_TIMEOUT_SECS, graced, run_until_transition,
    timeout_secs, validated_until,
};
use crate::cli_adapter::{CliAdapter, DEFAULT_CALL_TIMEOUT};
use crate::cli_inputs::{argv, schema, strict};
use crate::tools::ToolError;

#[cfg(test)]
mod tests;

/// A bounded `timeout_secs`: the CLI's `--timeout` takes a duration and
/// allows waiting forever, which a tool call must not.
fn timeout_schema(description: &str) -> Value {
    json!({
        "type": "integer",
        "minimum": 1,
        "maximum": crate::tools::MAX_TIMEOUT_SECS,
        "description": description,
    })
}

// -----------------------------------------------------------------------------
// wait — the EDGE read.
// -----------------------------------------------------------------------------

pub(super) fn wait_schema() -> Value {
    schema(
        "phux_agent_wait",
        "Block until a pane's agent TRANSITIONS into one of `until` (default: idle, blocked, \
         done — the three ways a turn ends), then return the result document. Set `any` to wait \
         for the first matching transition from any local agent in the fleet; `target` and `any` \
         are mutually exclusive. \
         EDGE-TRIGGERED, and that is the whole point of the verb: a pane ALREADY RESTING in a \
         target state does not satisfy it and the call ends at the deadline with \
         `satisfied: false`. Read that as \"no transition was observed\", never as \"still \
         working\" — `idle` is the detector's fail-safe fallthrough, equally true of a finished \
         agent and a crashed one, so a gate satisfied by that level would pass on a corpse. \
         `phux_agent_show` is the level read. \
         SOUND USE: waiting on an agent someone else is driving. UNSOUND USE: \"did the prompt I \
         just sent finish?\" — a send and a wait are two tool calls on two connections with no \
         shared ordering point, so a fast agent can start and finish before this call subscribes \
         (ADR-0076 point 6). Use phux_agent_prompt for that question: it fuses delivery and the \
         transition wait in one process. \
         Result: the canonical document — `satisfied`, `baseline`, `state`, `edge` \
         {from, to, via}, `agent`, `observations` {edges, pushes, polls}, and `detection` with \
         the detector's confidence and sources.",
        &["target", "any", "until", "timeout_secs", "socket"],
        &json!({
            "until": {
                "maxItems": 4,
                "description": "States to wait for, OR-ed. Omit for idle/blocked/done. `unknown` is not spellable: a withdrawn record is a departure, reported as an error.",
            },
            "timeout_secs": timeout_schema(
                "Give up after this many seconds and report `satisfied: false`. Default 600; bounded to 1..=3600. Unlike the CLI there is no unbounded mode — a tool call that never returns wedges the host.",
            ),
        }),
    )
}

pub(super) async fn wait(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    validated_until(args)?;
    strict(args, &wait_schema())?;
    if args["any"] == true && args.get("target").is_some() {
        return Err(ToolError::new("`target` and `any` are mutually exclusive"));
    }
    let timeout_secs = timeout_secs(args, WAIT_DEFAULT_TIMEOUT_SECS)?;
    let mut args = args.clone();
    args["timeout_secs"] = json!(timeout_secs);
    let argv = argv("phux_agent_wait", &args);
    run_until_transition(adapter, argv, timeout_secs, "phux agent wait").await
}

// -----------------------------------------------------------------------------
// send_keys — the identity-checked write.
// -----------------------------------------------------------------------------

pub(super) fn send_keys_schema() -> Value {
    schema(
        "phux_agent_send_keys",
        "Send keys to a pane, but only if it still hosts the expected agent. The \
         agent-addressed sibling of phux_send_keys: it re-reads the pane's phux.agent/v1 record \
         immediately before writing and REFUSES if the occupant changed, so a prompt cannot land \
         in a shell that replaced the agent it was meant for. Use phux_send_keys when a pane, \
         not an agent, is what you mean. Validation is all-or-nothing: every key spec is checked \
         before a single byte is written, so a typo in the third key cannot leave the first two \
         delivered. The whole batch uses acknowledged APPLY_INPUT. Success means write and flush \
         completed on the PTY master (bytes reached the kernel tty queue), not that the agent \
         consumed them. INPUT_DELIVERY_UNKNOWN is terminal: inspect the pane and do not resend.",
        &["target", "keys", "expect_agent", "expect_kind", "socket"],
        &json!({ "keys": { "minItems": 1 } }),
    )
}

pub(super) async fn send_keys(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    strict(args, &send_keys_schema())?;
    adapter
        .run_json(argv("phux_agent_send_keys", args), DEFAULT_CALL_TIMEOUT)
        .await
}

// -----------------------------------------------------------------------------
// prompt — fused acknowledged submit and transition wait.
// -----------------------------------------------------------------------------

pub(super) fn prompt_schema() -> Value {
    schema(
        "phux_agent_prompt",
        "Deliver one single-line prompt through acknowledged, idempotent APPLY_INPUT and wait \
         in the same process for a post-delivery lifecycle transition. This is the sound MCP \
         completion primitive: splitting delivery and phux_agent_wait across calls can miss a \
         fast turn. Admission is per pane: prompts to different panes run in parallel; serialize prompts to one pane. \
         Success is a kernel tty-queue receipt, not proof the agent consumed the prompt. A \
         timeout returns the canonical document with transition_observed=false; delivery still \
         occurred. INPUT_DELIVERY_UNKNOWN is terminal: inspect the pane and do not resend.",
        &[
            "target",
            "text",
            "expect_agent",
            "expect_kind",
            "until",
            "timeout_secs",
            "socket",
        ],
        &json!({
            // The CLI's text says the flag needs `--wait`, which this tool always passes.
            "until": {
                "maxItems": 4,
                "description": "Post-delivery states to wait for, OR-ed. Default: idle, blocked, done.",
            },
            "timeout_secs": timeout_schema(
                "Completion deadline in seconds. Default 600; bounded to 1..=3600.",
            ),
        }),
    )
}

pub(super) async fn prompt(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    validated_until(args)?;
    strict(args, &prompt_schema())?;
    if args["text"]
        .as_str()
        .is_some_and(|text| text.contains(['\n', '\r']))
    {
        return Err(ToolError::new("`text` must be a single line"));
    }
    let timeout_secs = timeout_secs(args, WAIT_DEFAULT_TIMEOUT_SECS)?;
    let mut args = args.clone();
    args["timeout_secs"] = json!(timeout_secs);
    args["wait"] = json!(true);
    let argv = argv("phux_agent_prompt", &args);
    run_until_transition(adapter, argv, timeout_secs, "phux agent prompt").await
}

// -----------------------------------------------------------------------------
// answer — correlate one live ask and deliver a validated answer.
// -----------------------------------------------------------------------------

pub(super) fn answer_schema() -> Value {
    schema(
        "phux_agent_answer",
        "Answer one exact live agent ask. The ask id must still match, and so must the \
         `revision` that phux_agent_questions gave: pass it, so that a question that changed \
         since is not answered. The answer must be \
         either a 1-based published choice or explicit text. Text outside the published \
         suggestions requires allow_unlisted=true. Delivery is one acknowledged, idempotent \
         paste-plus-Enter batch; stale or unidentified asks write nothing.",
        &[
            "target",
            "id",
            "revision",
            "choice",
            "text",
            "allow_unlisted",
            "socket",
        ],
        &json!({
            "revision": { "type": "integer", "minimum": 0 },
            "choice": { "type": "integer", "minimum": 1 },
        }),
    )
}

pub(super) async fn answer(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    strict(args, &answer_schema())?;
    if args.get("choice").is_some() == args.get("text").is_some() {
        return Err(ToolError::new("provide exactly one of `choice` or `text`"));
    }
    if args["allow_unlisted"] == true && args.get("text").is_none() {
        return Err(ToolError::new("`allow_unlisted` requires `text`"));
    }
    adapter
        .run_json(argv("phux_agent_answer", args), DEFAULT_CALL_TIMEOUT)
        .await
}

// -----------------------------------------------------------------------------
// start — launch into an existing shell pane and await readiness.
// -----------------------------------------------------------------------------

pub(super) fn start_schema() -> Value {
    schema(
        "phux_agent_start",
        "Start an agent inside an existing shell pane without creating, splitting, or moving \
         layout, then wait for the first detector publication proving readiness. The kind must \
         have a detection manifest. force skips the shell-at-prompt precondition but does not \
         weaken readiness; a timeout means the command was typed but readiness was not observed.",
        &[
            "name",
            "kind",
            "target",
            "integration",
            "timeout_secs",
            "force",
            "args",
            "socket",
        ],
        &json!({
            "timeout_secs": timeout_schema(
                "Readiness deadline in seconds. Default 60; bounded to 1..=3600.",
            ),
        }),
    )
}

pub(super) async fn start(args: &Value, adapter: &CliAdapter) -> Result<Value, ToolError> {
    strict(args, &start_schema())?;
    let timeout_secs = timeout_secs(args, START_DEFAULT_TIMEOUT_SECS)?;
    let mut args = args.clone();
    args["timeout_secs"] = json!(timeout_secs);
    adapter
        .run_json(argv("phux_agent_start", &args), graced(timeout_secs))
        .await
}
