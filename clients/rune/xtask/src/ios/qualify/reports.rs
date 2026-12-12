//! The credential-free reports the app writes (QualificationProbe.swift),
//! and what each must prove.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::diagnostics::{Row, row};
use super::lane::is_uuid;

pub(crate) const SESSION: &str = "rune-ios-native";
pub(crate) const COMPOSER_MARKER: &str = "RUNE_IOS_COMPOSER_OK";
pub(crate) const OPENCODE_MARKER: &str = "SYNTHETIC-STUB-REPLY-OK:";
/// Where the retained launch binding came from: the server's own scoped
/// session listing and exact agent-session record, never a title.
pub(crate) const BINDING_SOURCE: &str = "server agent_session log + scoped session listing";
pub(crate) const INPUT_GATE: &str = "rune-input-gate.json";
#[rustfmt::skip]
pub(crate) const INPUT_CONTRACTS: [&str; 23] = [
    "field-editing", "rejected-edit", "composition-revision", "raw-composition",
    "raw-replacement", "raw-cursor", "hardware-routing", "directional-selection", "dismissal",
    "pairing-import", "pairing-confirmation", "pairing-save-retry", "pairing-cancelled-identity",
    "tailnet-account", "tailnet-errors", "tailnet-import", "native-control-stability",
    "native-control-teardown", "earlier-app-scenes", "earlier-app-hosts",
    "haptics-prepared-and-ordered", "reader-elements", "reader-actions",
];
pub(crate) const GLASS_SIGNAL: &str = "sh.phux.rune.qualification.glass";
pub(crate) const TOP_BAR: [&str; 2] = ["phone-back", "phone-more"];
pub(crate) const DOCK: &str = "phone-session-new";
pub(crate) const DONE: &str = "phone-navigation-close";

type Node = Map<String, Value>;

/// Each `expected` field present in `value` with exactly that JSON type and value.
pub(crate) fn require(value: &Value, expected: &Value, context: &str) -> Result<()> {
    for (field, wanted) in expected.as_object().into_iter().flatten() {
        let found = value.get(field).unwrap_or(&Value::Null);
        ensure!(found == wanted, "invalid {context} {field}: {found}");
    }
    Ok(())
}

fn frames(report: &Value) -> Option<u64> {
    report.get("frames")?.as_u64().filter(|frames| *frames >= 1)
}

fn terminal(report: &Value) -> Option<&str> {
    let id = report.get("terminal_id")?.as_str()?;
    Some(id).filter(|id| !id.trim().is_empty())
}

fn composer_claimed(report: &Value) -> bool {
    report.get("composer_through_native") == Some(&Value::Bool(true))
}

/// The process connected with the requested transport and onboarding
/// phase, drew, and took native input through every contract group.
pub(crate) fn validate_report(report: &Value, transport: &str, resumed: bool) -> Result<()> {
    let error = report.get("error").unwrap_or(&Value::Null);
    if !matches!(error, Value::Null | Value::Bool(false)) && error != "" {
        let error = error.as_str().unwrap_or("(not text)");
        bail!("native qualification error: {error}");
    }
    let mut expected = json!({
        "schema": 1, "session": SESSION, "connected": true, "input_ready": true,
        "input_refusals": 0, "input_through_native": true, "marker_seen": true,
        "transport": format!("paired-{transport}"), "onboarding_import": !resumed,
        "onboarding_confirmed": !resumed, "resumed_identity": resumed, "surface_at_scale": true,
    });
    if !resumed {
        expected["composer_through_native"] = true.into();
    }
    require(report, &expected, "qualification")?;
    if composer_claimed(report) {
        let composer = report.get("composer").filter(|c| c.is_object());
        let composer = composer.context("qualification has no composer receipt state")?;
        let done = json!({"draft_empty": true, "pending": false});
        require(composer, &done, "qualification composer")?;
    }
    frames(report).context("qualification drew no frames")?;
    terminal(report).context("qualification has no terminal identity")?;
    validate_input_contracts(report.get("input_contracts"))?;
    let key = report.get("key_id").and_then(Value::as_str);
    let key = key.is_some_and(is_uuid);
    ensure!(key, "qualification has no public device-key tag");
    Ok(())
}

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

/// The independent native journey: the supplied agent, a field-only prompt,
/// the real Send control, one native question answer, the loopback model's
/// echoed and answered responses, and the in-app launch of a distinct agent
/// before the original one is resumed.
pub(crate) fn validate_opencode(
    receipt: &Value,
    agent: &str,
    native: &str,
    prompt: &str,
) -> Result<()> {
    let expected = json!({
        "schema": 1, "agent": agent, "prompt": prompt, "input_kind": "field",
        "field_label": "OpenCode prompt", "send": "opencode-phone-send",
        "stop": "opencode-phone-stop", "stop_prompt": super::opencode::STOP_PROMPT,
        "response": format!("{OPENCODE_MARKER} {prompt}"),
        "question_prompt": super::opencode::QUESTION_PROMPT,
        "question_option": "q-opt-0",
        "question_label": super::opencode::QUESTION_OPTION,
        "question_selected": true,
        "question_submit": "q-next",
        "question_submit_label": "Submit",
        "question_submit_presses": 1,
        "question_response": super::opencode::QUESTION_REPLY,
        "launched_live": true, "launched_fresh": true, "launch_presses": 1,
        "launch_status_seen": true, "launched_provider": "opencode",
        "mixed_terminal": true, "resumed_agent": agent,
        "resumed_turn": format!("{OPENCODE_MARKER} {prompt}"),
    });
    require(receipt, &expected, "OpenCode journey")?;
    frames(receipt).context("OpenCode journey drew no frames")?;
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
    let launched = local_resource(receipt.get("launched_agent"))
        .context("OpenCode journey has no local launched agent")?;
    ensure!(
        launched != agent && rows.contains(&launched),
        "OpenCode journey's launched agent is not one of its new rows"
    );
    let parent = local_resource(receipt.get("launched_parent"))
        .context("OpenCode journey has no local launched parent")?;
    ensure!(
        rows.contains(&parent) && parent != launched,
        "OpenCode journey's launched parent is not the other new row"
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
/// launched agent, then resumed the original agent and found its earlier
/// distinctive turn.
pub(crate) fn validate_opencode_resume(
    receipt: &Value,
    agent: &str,
    launched: &str,
    prompt: &str,
) -> Result<()> {
    let expected = json!({
        "schema": 1, "original": agent, "launched": launched,
        "relaunched_identity": true, "launched_live": true, "original_live": true,
        "original_turn": format!("{OPENCODE_MARKER} {prompt}"),
    });
    require(receipt, &expected, "OpenCode reconnect")?;
    frames(receipt).context("OpenCode reconnect drew no frames")?;
    Ok(())
}

/// Every named contract group passed, each listed once.
pub(crate) fn validate_input_contracts(contracts: Option<&Value>) -> Result<()> {
    let listed = contracts.and_then(Value::as_array).into_iter().flatten();
    let names: Option<Vec<&str>> = listed.map(Value::as_str).collect();
    let names = names.unwrap_or_default();
    let unique: BTreeSet<&str> = names.iter().copied().collect();
    let all = INPUT_CONTRACTS.iter().all(|c| unique.contains(c));
    let passed = all && unique.len() == names.len();
    ensure!(passed, "native UIKit input contract groups did not pass");
    Ok(())
}

/// Accessibility nodes, preorder: only `children` are walked, never metadata.
fn nodes<'a>(node: &'a Value, found: &mut Vec<&'a Node>) -> Result<()> {
    let role = node.get("role").is_some_and(Value::is_string);
    let node = node.as_object().filter(|_| role);
    found.push(node.context("invalid native accessibility tree node")?);
    match node.and_then(|n| n.get("children")) {
        None => Ok(()),
        Some(Value::Array(children)) => children.iter().try_for_each(|c| nodes(c, found)),
        Some(_) => bail!("invalid native accessibility tree children"),
    }
}

fn name(node: &Node) -> Option<&str> {
    node.get("name").and_then(Value::as_str)
}

/// The terminal exposes its screen as a read-only value. Older grids
/// expose individual labels instead. Neither model uses the grid's name.
fn grid_has(grid: &Node, marker: &str) -> Result<bool> {
    let witness = format!("[[{marker}]]");
    let contains = |text: &str| !marker.is_empty() && text.replace('\n', "").contains(&witness);
    if grid.get("role").and_then(Value::as_str) == Some("terminal") {
        return Ok(grid
            .get("value")
            .and_then(Value::as_str)
            .is_some_and(contains));
    }
    let mut found = Vec::new();
    let children = grid.get("children").and_then(Value::as_array);
    for child in children.into_iter().flatten() {
        nodes(child, &mut found)?;
    }
    let label = |n: &&&Node| n.get("role").and_then(Value::as_str) == Some("label");
    let text: String = found.iter().filter(label).filter_map(|n| name(n)).collect();
    Ok(contains(&text))
}

/// The tree names the session and shows `marker` (and the composer's output,
/// if claimed) in the one selected grid the report's frames are bound to.
pub(crate) fn validate_tree(tree: &Value, report: &Value, marker: &str) -> Result<()> {
    let mut found = Vec::new();
    nodes(tree, &mut found)?;
    let frames = frames(report).context("qualification tree has no presented frame")?;
    let terminal = terminal(report).context("qualification tree has no terminal identity")?;
    let seen = json!({"tree_marker_seen": true, "tree_frames": frames});
    require(report, &seen, "qualification tree")?;
    let metadata = tree.get("qualification").filter(|m| m.is_object());
    let metadata = metadata.context("native view tree has no qualification metadata")?;
    let bound = json!({"schema": 1, "marker": marker, "frames": frames, "terminal_id": terminal});
    require(metadata, &bound, "qualification tree")?;
    let session = |node: &&Node| name(node).is_some_and(|n| n.contains(SESSION));
    if !found.iter().any(session) {
        bail!("native view tree does not show the qualification session");
    }
    let key = format!("grid-{terminal}");
    let selected = |n: &&&Node| n.get("key").and_then(Value::as_str) == Some(&key);
    let grids: Vec<_> = found.iter().filter(selected).collect();
    let [grid] = grids.as_slice() else {
        bail!("native view tree does not identify the selected terminal grid");
    };
    if !grid_has(grid, marker)? {
        bail!("native selected terminal grid does not show the qualification marker");
    }
    if composer_claimed(report) && !grid_has(grid, COMPOSER_MARKER)? {
        bail!("native selected terminal grid does not show the composer output marker");
    }
    Ok(())
}

/// The timeout suffix naming a shown terminal that never took input.
pub(crate) fn input_gate_reason(documents: &Path) -> &'static str {
    let gate = std::fs::read(documents.join(INPUT_GATE)).unwrap_or_default();
    let gate: Value = serde_json::from_slice(&gate).unwrap_or_default();
    let stuck = json!({"frame_shown": true, "input_ready": false});
    if require(&gate, &stuck, INPUT_GATE).is_err() {
        return "";
    }
    "; a terminal frame was shown but input_ready never became true \
     (the shown terminal's attach_terminal was never acknowledged)"
}

/// The trace's first `input_ready` row, then the first `input_injected` on
/// the same attempt at or after it, as log lines; none if either is absent.
pub(crate) fn input_order_lines(label: &str, text: &str) -> Vec<String> {
    let mut ready = None;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let Ok(row) = row(line) else { break };
        let Some(first) = &ready else {
            ready = Some(row).filter(|row| row.phase == "input_ready");
            continue;
        };
        let same = (row.connection, row.attempt) == (first.connection, first.attempt);
        if row.phase != "input_injected" || !same || row.elapsed_ms < first.elapsed_ms {
            continue;
        }
        let stamp = |row: &Row| {
            let (elapsed, process) = (row.elapsed_ms, row.process_elapsed_ms);
            format!("elapsed_ms={elapsed} process_elapsed_ms={process}")
        };
        let ready = format!("{label}: input_ready input_ready:true {}", stamp(first));
        let injected = format!("{label}: input_injected InputKey {}", stamp(&row));
        return vec![ready, injected];
    }
    Vec::new()
}

#[derive(Deserialize)]
struct Control {
    id: String,
    label: String,
    shown: bool,
    frame: [f64; 4],
    #[serde(default)]
    enabled: bool,
}

#[derive(Deserialize)]
struct Glass {
    schema: u64,
    tapped: Option<String>,
    terminal: Vec<Control>,
    sessions: Vec<Control>,
}

fn find<'a>(controls: &'a [Control], id: &str) -> Option<&'a Control> {
    controls.iter().find(|c| c.id == id)
}

/// The terminal's top bar was native glass; tapping its real back button
/// opened Sessions, whose page hid that bar's glass and showed the dock's.
pub(crate) fn validate_glass(glass: &Value) -> Result<()> {
    let glass = Glass::deserialize(glass).context("invalid Liquid Glass qualification")?;
    let tapped = glass.tapped.as_deref() == Some("phone-back");
    let tapped = glass.schema == 1 && tapped;
    ensure!(tapped, "invalid Liquid Glass qualification");
    for control in glass.terminal.iter().chain(&glass.sessions) {
        let [_, _, width, height] = control.frame;
        let sized = width >= 44.0 && height >= 44.0;
        let usable = sized && control.shown && !control.label.is_empty();
        ensure!(usable, "invalid Liquid Glass control: {}", control.id);
    }
    let enabled = |id: &&str| find(&glass.terminal, id).is_some_and(|c| c.enabled);
    let glassy = TOP_BAR.iter().all(enabled);
    ensure!(glassy, "terminal top bar is not native glass");
    let covered = TOP_BAR.iter().any(|id| find(&glass.sessions, id).is_some());
    let dock = find(&glass.sessions, DOCK);
    let done = find(&glass.sessions, DONE);
    let shown = !covered && dock.is_some() && done.is_some();
    ensure!(shown, "Sessions page glass is wrong");
    let enabled = dock.is_some_and(|d| d.enabled);
    ensure!(enabled, "the connected Sessions dock is disabled");
    Ok(())
}

/// A scene receipt: `rune-background.json`, `rune-foreground.json` or
/// `rune-lifecycle.json`.
#[derive(Deserialize)]
pub(crate) struct Scene {
    schema: u64,
    background_frames: Option<u64>,
    resumed_frames: Option<u64>,
    foreground_marker: Option<String>,
    marker_seen: Option<bool>,
    pub input_through_native: Option<bool>,
}

impl Scene {
    pub(crate) fn parse(data: &[u8]) -> Result<Self> {
        let scene: Option<Self> = serde_json::from_slice(data).ok();
        let scene = scene.filter(|s| s.schema == 1);
        scene.context("invalid native lifecycle receipt")
    }

    pub(crate) fn background_frames(&self) -> Result<u64> {
        let frames = self.background_frames.filter(|f| *f > 0);
        frames.context("invalid native lifecycle background frames")
    }

    /// The cycle's challenge: an uppercase canonical UUID.
    pub(crate) fn foreground_marker(&self) -> Result<&str> {
        let upper = |m: &&str| is_uuid(m) && !m.bytes().any(|b| b.is_ascii_lowercase());
        let marker = self.foreground_marker.as_deref().filter(upper);
        marker.context("invalid native lifecycle foreground marker")
    }
}

/// The resumed process drew past the background baseline, on the same
/// live terminal, for this cycle's challenge.
pub(crate) fn validate_cycle(background: &Scene, resumed: &Scene) -> Result<()> {
    let baseline = background.background_frames()?;
    let marker = Some(background.foreground_marker()?);
    let same = resumed.background_frames()? == baseline
        && resumed.resumed_frames.is_some_and(|f| f > baseline)
        && resumed.marker_seen == Some(true)
        && resumed.foreground_marker.as_deref() == marker;
    if !same {
        bail!("native lifecycle did not resume the same live terminal");
    }
    Ok(())
}
