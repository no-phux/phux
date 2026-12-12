//! The app-written `OpenCode` receipts and the exact shape each must prove.
//! Pane identities come from the rendered tree; the host joins the launched
//! one to the server's own documents before success.

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};

use super::{QUESTION_OPTION, QUESTION_PROMPT, QUESTION_REPLY, STOP_PROMPT};
use crate::ios::qualify::reports::{OPENCODE_MARKER, SESSION, require};

/// Where the retained launch binding came from: the server's own scoped
/// session listing and exact agent-session record, never a title.
pub(crate) const BINDING_SOURCE: &str = "server agent-session log + scoped session listing";

/// A local wire resource (`@N`), the form both the phone's native tree and
/// the server's scoped listing spell.
pub(crate) fn local_resource(value: Option<&Value>) -> Option<&str> {
    let text = value?.as_str()?;
    let digits = text.strip_prefix('@')?;
    (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())).then_some(text)
}

/// The two Sessions rows that appeared after the one New press: the app
/// observed them in its native tree, and the server says which is the agent
/// and which its guardian terminal.
pub(crate) fn launched_rows(receipt: &Value) -> Result<[&str; 2]> {
    let rows = receipt
        .get("launched_rows")
        .and_then(Value::as_array)
        .context("the launch receipt has no new Sessions rows")?;
    let ids: Option<Vec<&str>> = rows.iter().map(|row| local_resource(Some(row))).collect();
    let ids = ids.context("a new Sessions row is not a local resource")?;
    let [first, second] = ids.as_slice() else {
        bail!("the launch added {} Sessions rows, not two", ids.len());
    };
    ensure!(first != second, "the launch added the same row twice");
    Ok([first, second])
}

fn local_field<'a>(receipt: &'a Value, field: &str) -> Result<&'a str> {
    local_resource(receipt.get(field))
        .with_context(|| format!("OpenCode journey has no local {field}"))
}

fn boolean(receipt: &Value, field: &str) -> Result<()> {
    let value = receipt
        .get(field)
        .context(format!("OpenCode journey has no {field}"))?;
    ensure!(
        value.is_boolean(),
        "OpenCode journey {field} is not a boolean"
    );
    Ok(())
}

/// The independent native journey: the supplied agent, a field-only prompt,
/// the real Send control, one native question answer, the loopback model's
/// echoed and answered responses, and the in-app launch of a distinct agent
/// before the original one is resumed.
pub(crate) fn validate_opencode(
    receipt: &Value,
    agent: &str,
    native: &str,
    original_parent: &str,
    prompt: &str,
) -> Result<()> {
    let expected = json!({
        "schema": 1, "agent": agent, "prompt": prompt, "input_kind": "field",
        "field_label": "OpenCode prompt", "send": "opencode-phone-send",
        "stop": "opencode-phone-stop", "stop_prompt": STOP_PROMPT,
        "response": format!("{OPENCODE_MARKER} {prompt}"),
        "question_prompt": QUESTION_PROMPT,
        "question_option": "q-opt-0",
        "question_label": QUESTION_OPTION,
        "question_selected": true,
        "question_submit": "q-next",
        "question_submit_label": "Submit",
        "question_submit_presses": 1,
        "question_response": QUESTION_REPLY,
        "launched_live": true, "launched_fresh": true, "launch_presses": 1,
        "launched_provider": "opencode", "mixed_terminal": true,
        "resumed_agent": agent, "resumed_turn": format!("{OPENCODE_MARKER} {prompt}"),
        "resumed_turn_visible": true,
    });
    require(receipt, &expected, "OpenCode journey")?;
    boolean(receipt, "launch_status_seen")?;
    boolean(receipt, "resumed_turn_drawn")?;
    let frames = receipt
        .get("frames")
        .and_then(Value::as_u64)
        .filter(|frames| *frames >= 1);
    ensure!(frames.is_some(), "OpenCode journey drew no frames");
    let launch_frames = receipt.get("launch_frames").and_then(Value::as_u64);
    ensure!(
        launch_frames.is_some_and(|frames| frames >= 1),
        "OpenCode journey's launch pass drew no frames"
    );
    let rows = launched_rows(receipt)?;
    ensure!(
        !rows.contains(&agent),
        "OpenCode journey's new rows include the pre-created agent"
    );
    let launched = local_field(receipt, "launched_agent")?;
    ensure!(
        launched != agent && rows.contains(&launched),
        "OpenCode journey's launched agent is not one of its new rows"
    );
    ensure!(
        local_field(receipt, "auto_opened_agent")? == launched,
        "OpenCode journey's auto-opened pane is not the launched agent"
    );
    let parent = local_field(receipt, "launched_parent")?;
    ensure!(
        rows.contains(&parent) && parent != launched,
        "OpenCode journey's launched parent is not the other new row"
    );
    ensure!(
        local_field(receipt, "resumed_pane")? == agent,
        "OpenCode journey resumed a different pane than the pre-created agent"
    );
    ensure!(
        local_field(receipt, "mixed_terminal_pane")? == original_parent,
        "OpenCode journey's terminal is not the pre-created agent's parent"
    );
    let native_id = receipt
        .get("launched_native_id")
        .and_then(Value::as_str)
        .filter(|id| id.starts_with("ses_") && id.len() > "ses_".len())
        .context("OpenCode journey has no launched OpenCode native id")?;
    ensure!(
        native_id != native,
        "OpenCode journey's launched native id is the pre-created session"
    );
    ensure!(
        local_resource(receipt.get("resumed_agent")) == Some(agent),
        "OpenCode journey did not resume the pre-created agent"
    );
    let binding = receipt
        .get("binding")
        .filter(|binding| binding.is_object())
        .context("OpenCode journey has no server launch binding")?;
    let source = json!({"source": BINDING_SOURCE, "session": SESSION});
    require(binding, &source, "OpenCode launch binding")?;
    let key = binding
        .get("session_key")
        .and_then(Value::as_str)
        .filter(|key| !key.trim().is_empty());
    ensure!(key.is_some(), "OpenCode launch binding has no SessionKey");
    Ok(())
}

/// The relaunched app reconnected from its saved identity, opened the exact
/// launched agent's painted pane, then resumed the original agent and found
/// its earlier turn whole and visible in that pane.
pub(crate) fn validate_opencode_resume(
    receipt: &Value,
    agent: &str,
    launched: &str,
    prompt: &str,
) -> Result<()> {
    let expected = json!({
        "schema": 1, "original": agent, "launched": launched,
        "original_pane": agent, "launched_pane": launched,
        "relaunched_identity": true, "launched_live": true, "original_live": true,
        "original_turn": format!("{OPENCODE_MARKER} {prompt}"),
        "original_turn_visible": true,
    });
    require(receipt, &expected, "OpenCode reconnect")?;
    boolean(receipt, "original_turn_drawn")?;
    let frames = receipt
        .get("frames")
        .and_then(Value::as_u64)
        .filter(|frames| *frames >= 1);
    ensure!(frames.is_some(), "OpenCode reconnect drew no frames");
    Ok(())
}
