//! The `OpenCode` receipt and its server binding: the direct journey, the
//! one in-app launch, the resumed original, and the relaunch.

use serde_json::{Value, json};

use super::super::opencode::binding::{LaunchBinding, LaunchDocuments, validate_launch_binding};
use super::super::reports::{
    BINDING_SOURCE, OPENCODE_MARKER, SESSION, validate_opencode, validate_opencode_resume,
};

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

fn opencode_receipt(agent: &str, prompt: &str) -> Value {
    let native = "ses_precreated";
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
        "launched_rows": ["@4", "@5"], "launch_presses": 1, "launch_status_seen": true,
        "launch_frames": 6, "launched_live": true, "launched_fresh": true,
        "launched_agent": "@4", "launched_parent": "@5",
        "launched_native_id": "ses_launched", "launched_provider": "opencode",
        "resumed_agent": agent, "resumed_turn": response, "mixed_terminal": true,
        "binding": {"source": BINDING_SOURCE, "session": SESSION, "session_key": "session-key"},
        "native_id": native,
    })
}

#[test]
fn opencode_journey_receipt_requires_the_agent_field_send_echo_answer_and_launch() {
    let agent = "@3";
    let prompt = PROMPT;
    let receipt = opencode_receipt(agent, prompt);
    validate_opencode(&receipt, agent, "ses_precreated", prompt).unwrap();
    for (field, value) in [
        ("agent", json!("@9")),
        ("prompt", json!("other")),
        ("input_kind", json!("terminal")),
        ("field_label", json!("Terminal message")),
        ("send", json!("phone-compose-send")),
        ("stop", json!("phone-compose-send")),
        ("stop_prompt", json!("other")),
        ("response", json!("not the stub")),
        (
            "response",
            json!(format!(
                "{OPENCODE_MARKER} {prompt} followed by something else"
            )),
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
        ("launched_rows", json!(["@4"])),
        ("launched_rows", json!(["@4", "@5", "@6"])),
        ("launched_rows", json!(["@4", "@4"])),
        ("launched_rows", json!(["@3", "@5"])),
        ("launched_rows", json!(["@4", "ses_launched"])),
        ("launched_rows", json!([4, 5])),
        ("launch_presses", json!(0)),
        ("launch_presses", json!(2)),
        ("launch_presses", json!(true)),
        ("launch_status_seen", json!(false)),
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
        ("mixed_terminal", json!(false)),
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
            validate_opencode(&bad, agent, "ses_precreated", prompt).is_err(),
            "{field}={value}"
        );
    }
    for field in [
        "response",
        "launched_rows",
        "launch_frames",
        "launched_agent",
        "launched_parent",
        "launched_native_id",
        "resumed_agent",
        "resumed_turn",
        "binding",
    ] {
        assert!(
            validate_opencode(&without(&receipt, field), agent, "ses_precreated", prompt).is_err(),
            "{field}"
        );
    }
    // The same native id for both agents is not a launch.
    let same = with(&receipt, "launched_native_id", json!("ses_precreated"));
    assert!(validate_opencode(&same, agent, "ses_precreated", prompt).is_err());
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
fn launch_binding_joins_observed_rows_to_the_servers_own_identity() {
    let receipt = opencode_receipt("@3", PROMPT);
    let binding = validate_launch_binding(
        &receipt,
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

#[test]
fn launch_binding_rejects_missing_same_or_duplicate_rows() {
    let receipt = opencode_receipt("@3", PROMPT);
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
            listing,
        ),
        ("duplicate agent", receipt.clone(), duplicate),
        ("reused parent", receipt.clone(), reused),
    ] {
        assert_binding_rejected(name, &receipt, &listing, &original, &launched);
    }
}

#[test]
fn launch_binding_rejects_wrong_server_documents() {
    let receipt = opencode_receipt("@3", PROMPT);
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
    let receipt = opencode_receipt("@3", PROMPT);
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

#[test]
fn opencode_reconnect_receipt_requires_both_agents_and_the_earlier_turn() {
    let prompt = PROMPT;
    let receipt = json!({
        "schema": 1, "original": "@3", "launched": "@4", "relaunched_identity": true,
        "launched_live": true, "original_live": true,
        "original_turn": format!("{OPENCODE_MARKER} {prompt}"), "frames": 9,
    });
    validate_opencode_resume(&receipt, "@3", "@4", prompt).unwrap();
    for (field, value) in [
        ("original", json!("@9")),
        ("launched", json!("@3")),
        ("relaunched_identity", json!(false)),
        ("launched_live", json!(false)),
        ("original_live", json!(false)),
        ("original_turn", json!("other")),
        ("frames", json!(0)),
    ] {
        assert!(
            validate_opencode_resume(&with(&receipt, field, value.clone()), "@3", "@4", prompt)
                .is_err(),
            "{field}={value}"
        );
    }
    for field in ["original", "launched", "original_turn", "frames"] {
        assert!(
            validate_opencode_resume(&without(&receipt, field), "@3", "@4", prompt).is_err(),
            "{field}"
        );
    }
}
