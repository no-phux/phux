//! The `OpenCode` receipt and its server binding: the direct journey, the
//! one in-app launch, the resumed original, and the relaunch.

use serde_json::{Value, json};

use super::super::opencode::binding::{
    LaunchBinding, LaunchDocuments, enrich_launch, validate_launch_binding,
};
use super::super::opencode::receipts::{
    BINDING_SOURCE, validate_opencode, validate_opencode_resume,
};
use super::super::reports::{OPENCODE_MARKER, SESSION};

const PROMPT: &str = "RUNE-IOS-OPENCODE-20261210";

fn with(value: &Value, key: &str, new: Value) -> Value {
    let mut value = value.clone();
    value[key] = new;
    value
}

fn without(value: &Value, key: &str) -> Value {
    let mut value = value.clone();
    value.as_object_mut().unwrap().remove(key);
    value
}

/// The exact keys the unenriched Swift launch receipt writes.
fn raw_receipt(agent: &str, prompt: &str) -> Value {
    let response = format!("{OPENCODE_MARKER} {prompt}");
    json!({
        "schema": 1, "agent": agent, "prompt": prompt, "response": response, "frames": 8,
        "input_kind": "field", "field_label": "OpenCode prompt",
        "send": "opencode-phone-send", "stop": "opencode-phone-stop",
        "stop_prompt": super::super::opencode::STOP_PROMPT,
        "question_prompt": super::super::opencode::QUESTION_PROMPT,
        "question_option": "q-opt-0", "question_label": "Cedar",
        "question_selected": true, "question_submit": "q-next",
        "question_submit_label": "Submit", "question_submit_presses": 1,
        "question_response": super::super::opencode::QUESTION_REPLY,
        "launched_rows": ["@4", "@5"], "auto_opened_agent": "@4",
        "resumed_pane": agent, "mixed_terminal_pane": "@2",
        "launch_presses": 1, "launch_status_seen": true, "launch_frames": 6,
        "launched_live": true, "launched_fresh": true,
        "resumed_agent": agent, "resumed_turn": response,
        "resumed_turn_visible": true, "resumed_turn_drawn": true,
        "mixed_terminal": true,
    })
}

fn binding_listing() -> Value {
    json!({
        "sessions": [{"name": SESSION, "key": "session-key", "panes": [
            {"id": "@2", "cwd": "/tmp/work"},
            {"id": "@5", "cwd": "/tmp/work"},
        ]}],
        "resources": [
            {"id": "@3", "kind": "agent_session", "parent": "@2", "lifecycle": "running"},
            {"id": "@2", "kind": "terminal", "parent": null, "lifecycle": "running"},
            {"id": "@4", "kind": "agent_session", "parent": "@5", "lifecycle": "running"},
            {"id": "@5", "kind": "terminal", "parent": null, "lifecycle": "running"},
        ],
    })
}

fn binding_log(agent: &str, parent: &str, native: &str) -> Value {
    json!({"resource": agent, "parent": parent, "provider": "opencode",
        "native_id": native, "records": []})
}

fn launch_documents<'a>(
    listing: &'a Value,
    original: &'a Value,
    launched: &'a Value,
) -> LaunchDocuments<'a> {
    LaunchDocuments {
        session: SESSION,
        original_agent: "@3",
        original_native: "ses_precreated",
        original_parent: "@2",
        expected_cwd: "/tmp/work",
        listing,
        original_log: original,
        launched_log: launched,
    }
}

fn enriched(raw: &Value) -> (Value, LaunchBinding) {
    let binding = validate_launch_binding(
        raw,
        &launch_documents(
            &binding_listing(),
            &binding_log("@3", "@2", "ses_precreated"),
            &binding_log("@4", "@5", "ses_launched"),
        ),
    )
    .unwrap();
    let mut receipt = raw.clone();
    enrich_launch(&mut receipt, &binding);
    (receipt, binding)
}

#[test]
fn the_actual_app_receipt_is_enriched_before_the_journey_validates() {
    let raw = raw_receipt("@3", PROMPT);
    // The raw Swift receipt names only the observed rows and panes; without
    // the server-verified launch pair it can never pass.
    assert!(validate_opencode(&raw, "@3", "ses_precreated", "@2", PROMPT).is_err());
    let (receipt, binding) = enriched(&raw);
    assert_eq!(binding.agent, "@4");
    assert_eq!(binding.parent, "@5");
    assert_eq!(receipt["launched_agent"], "@4");
    assert_eq!(receipt["launched_parent"], "@5");
    assert_eq!(receipt["launched_native_id"], "ses_launched");
    assert_eq!(receipt["launched_provider"], "opencode");
    assert_eq!(receipt["binding"]["source"], BINDING_SOURCE);
    assert_eq!(receipt["binding"]["session"], SESSION);
    assert_eq!(receipt["binding"]["session_key"], "session-key");
    validate_opencode(&receipt, "@3", "ses_precreated", "@2", PROMPT).unwrap();
    // The status may mount only after the press; it is observed, not a gate.
    let statusless = with(&receipt, "launch_status_seen", json!(false));
    validate_opencode(&statusless, "@3", "ses_precreated", "@2", PROMPT).unwrap();
}

#[test]
fn all_eighteen_direct_field_corruptions_are_rejected() {
    let (receipt, _) = enriched(&raw_receipt("@3", PROMPT));
    let response = format!("{OPENCODE_MARKER} {PROMPT}");
    for (field, value) in [
        ("agent", json!("@4")),
        ("prompt", json!("other")),
        ("input_kind", json!("terminal")),
        ("field_label", json!("Terminal message")),
        ("send", json!("phone-compose-send")),
        ("stop", json!("phone-compose-send")),
        ("stop_prompt", json!("other")),
        ("response", json!("not the stub")),
        (
            "response",
            json!(format!("{response} followed by something else")),
        ),
        ("frames", json!(0)),
        ("question_prompt", json!("other")),
        ("question_option", json!("q-opt-1")),
        ("question_label", json!("Spruce")),
        ("question_selected", json!(false)),
        ("question_submit", json!("q-back")),
        ("question_submit_label", json!("Next")),
        ("question_submit_presses", json!(0)),
        ("question_response", json!("not the answered stub")),
    ] {
        let bad = with(&receipt, field, value.clone());
        assert!(
            validate_opencode(&bad, "@3", "ses_precreated", "@2", PROMPT).is_err(),
            "{field}={value}"
        );
    }
    assert!(
        validate_opencode(
            &without(&receipt, "response"),
            "@3",
            "ses_precreated",
            "@2",
            PROMPT
        )
        .is_err(),
        "response"
    );
}

#[test]
fn launch_binding_joins_the_painted_auto_opened_pane_to_the_server_agent() {
    let raw = raw_receipt("@3", PROMPT);
    let binding = validate_launch_binding(
        &raw,
        &launch_documents(
            &binding_listing(),
            &binding_log("@3", "@2", "ses_precreated"),
            &binding_log("@4", "@5", "ses_launched"),
        ),
    )
    .unwrap();
    assert_eq!(
        binding,
        LaunchBinding {
            agent: "@4".into(),
            parent: "@5".into(),
            native_id: "ses_launched".into(),
            session_key: "session-key".into(),
        }
    );
}

fn assert_binding_rejected(
    name: &str,
    receipt: &Value,
    listing: &Value,
    original: &Value,
    launched: &Value,
) {
    assert!(
        validate_launch_binding(receipt, &launch_documents(listing, original, launched)).is_err(),
        "{name}"
    );
}

#[test]
fn launch_binding_rejects_missing_same_or_duplicate_panes_and_rows() {
    let receipt = raw_receipt("@3", PROMPT);
    let listing = binding_listing();
    let original = binding_log("@3", "@2", "ses_precreated");
    let launched = binding_log("@4", "@5", "ses_launched");
    let mut duplicate = listing.clone();
    duplicate["resources"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": "@6", "kind": "agent_session", "parent": "@5",
            "lifecycle": "running"}));
    let mut reused = listing.clone();
    reused["resources"][2]["parent"] = json!("@2");
    for (name, receipt, listing) in [
        (
            "same resumed",
            with(&receipt, "resumed_agent", json!("@9")),
            listing.clone(),
        ),
        (
            "same rows",
            with(&receipt, "launched_rows", json!(["@3", "@5"])),
            listing.clone(),
        ),
        (
            "missing row",
            with(&receipt, "launched_rows", json!(["@4"])),
            listing.clone(),
        ),
        (
            "three rows",
            with(&receipt, "launched_rows", json!(["@4", "@5", "@6"])),
            listing.clone(),
        ),
        ("duplicate agent", receipt.clone(), duplicate),
        ("reused parent", receipt.clone(), reused),
    ] {
        assert_binding_rejected(name, &receipt, &listing, &original, &launched);
    }
    // The spawned rows can be correct while the app painted another pane.
    for (name, pane) in [("wrong original pane", "@3"), ("wrong terminal pane", "@5")] {
        let painted = with(&receipt, "auto_opened_agent", json!(pane));
        assert_binding_rejected(name, &painted, &listing, &original, &launched);
    }
    let absent = without(&receipt, "auto_opened_agent");
    assert_binding_rejected(
        "absent auto-opened pane",
        &absent,
        &listing,
        &original,
        &launched,
    );
    let wrong_resumed = with(&receipt, "resumed_pane", json!("@4"));
    assert_binding_rejected(
        "wrong resumed pane",
        &wrong_resumed,
        &listing,
        &original,
        &launched,
    );
    let wrong_terminal = with(&receipt, "mixed_terminal_pane", json!("@5"));
    assert_binding_rejected(
        "wrong terminal pane",
        &wrong_terminal,
        &listing,
        &original,
        &launched,
    );
    // A drawn off-screen turn is persistence evidence, never visibility.
    let hidden = with(&receipt, "resumed_turn_visible", json!(false));
    assert_binding_rejected("hidden-only turn", &hidden, &listing, &original, &launched);
}

#[test]
fn launch_binding_rejects_wrong_server_documents() {
    let receipt = raw_receipt("@3", PROMPT);
    let listing = binding_listing();
    let original = binding_log("@3", "@2", "ses_precreated");
    let launched = binding_log("@4", "@5", "ses_launched");
    let mut wrong_provider = launched.clone();
    wrong_provider["provider"] = json!("claude");
    for (name, launched_log) in [
        ("launched resource", binding_log("@9", "@5", "ses_launched")),
        ("launched parent", binding_log("@4", "@2", "ses_launched")),
        ("launched provider", wrong_provider),
        ("same native", binding_log("@4", "@5", "ses_precreated")),
        ("no native", binding_log("@4", "@5", "")),
        ("short native", binding_log("@4", "@5", "ses_")),
        (
            "foreign native",
            binding_log("@4", "@5", "not-a-service-session"),
        ),
    ] {
        assert_binding_rejected(name, &receipt, &listing, &original, &launched_log);
    }
    for (name, original_log) in [
        ("original native", binding_log("@3", "@2", "ses_other")),
        ("original parent", binding_log("@3", "@5", "ses_precreated")),
        (
            "original resource",
            binding_log("@4", "@2", "ses_precreated"),
        ),
        ("original provider", {
            let mut log = original.clone();
            log["provider"] = json!("claude");
            log
        }),
    ] {
        assert_binding_rejected(name, &receipt, &listing, &original_log, &launched);
    }
    for (name, listing) in [
        ("no sessions", json!({"resources": []})),
        (
            "no key",
            json!({"sessions": [{"name": SESSION}], "resources": []}),
        ),
        (
            "wrong session",
            json!({"sessions": [{"name": "other", "key": "session-key"}], "resources": []}),
        ),
        (
            "two sessions",
            json!({"sessions": [{"name": SESSION, "key": "session-key"},
                {"name": "other", "key": "other"}], "resources": []}),
        ),
        (
            "missing launched",
            json!({"sessions": [{"name": SESSION, "key": "session-key"}],
                "resources": [{"id": "@3", "kind": "agent_session", "parent": "@2",
                    "lifecycle": "running"}]}),
        ),
        (
            "wrong kind",
            json!({"sessions": [{"name": SESSION, "key": "session-key"}],
                "resources": [
                    {"id": "@3", "kind": "agent_session", "parent": "@2", "lifecycle": "running"},
                    {"id": "@4", "kind": "terminal", "parent": "@5", "lifecycle": "running"},
                    {"id": "@5", "kind": "terminal", "parent": null, "lifecycle": "running"}]}),
        ),
    ] {
        assert_binding_rejected(name, &receipt, &listing, &original, &launched);
    }
}

#[test]
fn launch_binding_rejects_a_wrong_or_absent_launch_directory() {
    let receipt = raw_receipt("@3", PROMPT);
    let original = binding_log("@3", "@2", "ses_precreated");
    let launched = binding_log("@4", "@5", "ses_launched");
    let mut wrong_cwd = binding_listing();
    wrong_cwd["sessions"][0]["panes"][1]["cwd"] = json!("/tmp/elsewhere");
    assert_binding_rejected("guardian cwd", &receipt, &wrong_cwd, &original, &launched);
    let mut no_cwd = binding_listing();
    no_cwd["sessions"][0]["panes"][1]["cwd"] = json!(null);
    assert_binding_rejected(
        "guardian cwd absent",
        &receipt,
        &no_cwd,
        &original,
        &launched,
    );
    let mut no_guardian = binding_listing();
    no_guardian["sessions"][0]["panes"] = json!([{"id": "@2", "cwd": "/tmp/work"}]);
    assert_binding_rejected(
        "guardian pane absent",
        &receipt,
        &no_guardian,
        &original,
        &launched,
    );
    let mut no_panes = binding_listing();
    no_panes["sessions"][0]
        .as_object_mut()
        .unwrap()
        .remove("panes");
    assert_binding_rejected("panes absent", &receipt, &no_panes, &original, &launched);
    let baseline = binding_listing();
    let relative = LaunchDocuments {
        expected_cwd: "work",
        ..launch_documents(&baseline, &original, &launched)
    };
    assert!(
        validate_launch_binding(&receipt, &relative).is_err(),
        "relative launch directory"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_private_tmp_alias_is_the_same_launch_directory() {
    let mut receipt = raw_receipt("@3", PROMPT);
    receipt["mixed_terminal_pane"] = json!("@2");
    let mut listing = binding_listing();
    listing["sessions"][0]["panes"][1]["cwd"] = json!("/private/tmp/work");
    let binding = validate_launch_binding(
        &receipt,
        &launch_documents(
            &listing,
            &binding_log("@3", "@2", "ses_precreated"),
            &binding_log("@4", "@5", "ses_launched"),
        ),
    )
    .unwrap();
    assert_eq!(binding.parent, "@5");
}

#[test]
fn opencode_reconnect_receipt_requires_painted_panes_and_a_visible_turn() {
    let receipt = json!({
        "schema": 1, "original": "@3", "launched": "@4",
        "original_pane": "@3", "launched_pane": "@4",
        "relaunched_identity": true, "launched_live": true, "original_live": true,
        "original_turn": format!("{OPENCODE_MARKER} {PROMPT}"),
        "original_turn_visible": true, "original_turn_drawn": true, "frames": 9,
    });
    validate_opencode_resume(&receipt, "@3", "@4", PROMPT).unwrap();
    for (field, value) in [
        ("original", json!("@9")),
        ("launched", json!("@3")),
        ("original_pane", json!("@4")),
        ("launched_pane", json!("@3")),
        ("relaunched_identity", json!(false)),
        ("launched_live", json!(false)),
        ("original_live", json!(false)),
        ("original_turn_visible", json!(false)),
        ("original_turn", json!("other")),
        ("frames", json!(0)),
    ] {
        assert!(
            validate_opencode_resume(&with(&receipt, field, value.clone()), "@3", "@4", PROMPT)
                .is_err(),
            "{field}={value}"
        );
    }
    for field in [
        "original",
        "launched",
        "original_pane",
        "launched_pane",
        "original_turn_visible",
        "original_turn",
        "frames",
    ] {
        assert!(
            validate_opencode_resume(&without(&receipt, field), "@3", "@4", PROMPT).is_err(),
            "{field}"
        );
    }
}

#[test]
fn opencode_launch_receipt_fields_are_strict() {
    let (receipt, _) = enriched(&raw_receipt("@3", PROMPT));
    for (field, value) in [
        ("launched_rows", json!(["@4"])),
        ("launched_rows", json!(["@4", "@5", "@6"])),
        ("launched_rows", json!(["@4", "@4"])),
        ("launched_rows", json!(["@3", "@5"])),
        ("launched_rows", json!(["@4", "ses_launched"])),
        ("launched_rows", json!([4, 5])),
        ("launch_presses", json!(0)),
        ("launch_presses", json!(2)),
        ("launch_presses", json!(true)),
        ("launch_status_seen", json!("true")),
        ("launch_frames", json!(0)),
        ("launch_frames", json!("6")),
        ("launched_live", json!(false)),
        ("launched_fresh", json!(false)),
        ("launched_agent", json!("@3")),
        ("launched_agent", json!("@6")),
        ("launched_agent", json!("OpenCode session")),
        ("launched_parent", json!("@4")),
        ("launched_parent", json!("@3")),
        ("launched_native_id", json!("ses_precreated")),
        ("launched_native_id", json!("ses_")),
        ("launched_native_id", json!("not-a-service-session")),
        ("launched_native_id", json!("")),
        ("launched_provider", json!("claude")),
        ("resumed_agent", json!("@9")),
        ("resumed_turn", json!("other")),
        ("resumed_turn_visible", json!(false)),
        ("resumed_turn_drawn", json!("true")),
        ("mixed_terminal", json!(false)),
        ("auto_opened_agent", json!("@3")),
        ("auto_opened_agent", json!("@5")),
        ("resumed_pane", json!("@4")),
        ("mixed_terminal_pane", json!("@5")),
        (
            "binding",
            json!({"source": "title", "session": SESSION, "session_key": "session-key"}),
        ),
        (
            "binding",
            json!({"source": BINDING_SOURCE, "session": "other", "session_key": "session-key"}),
        ),
        (
            "binding",
            json!({"source": BINDING_SOURCE, "session": SESSION, "session_key": " "}),
        ),
    ] {
        let bad = with(&receipt, field, value.clone());
        assert!(
            validate_opencode(&bad, "@3", "ses_precreated", "@2", PROMPT).is_err(),
            "{field}={value}"
        );
    }
    for field in [
        "launched_rows",
        "launch_status_seen",
        "launch_frames",
        "launched_agent",
        "launched_parent",
        "launched_native_id",
        "auto_opened_agent",
        "resumed_pane",
        "mixed_terminal_pane",
        "resumed_turn_visible",
        "resumed_turn_drawn",
        "binding",
    ] {
        assert!(
            validate_opencode(
                &without(&receipt, field),
                "@3",
                "ses_precreated",
                "@2",
                PROMPT
            )
            .is_err(),
            "{field}"
        );
    }
}
