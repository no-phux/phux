//! What each app report must prove: publication, onboarding, contracts,
//! the selected grid, Liquid Glass and lifecycle receipts.

use serde_json::{Value, json};

use super::super::lane::MARKER;
use super::super::reports::*;
use super::{paired_evidence, valid_report};

const COMPOSER: &str = "[[RUNE_IOS_COMPOSER_OK]]";

fn report_for(transport: &str, resumed: bool) -> Value {
    let mut report = valid_report();
    report["resumed_identity"] = resumed.into();
    report["onboarding_import"] = (!resumed).into();
    report["onboarding_confirmed"] = (!resumed).into();
    report["transport"] = format!("paired-{transport}").into();
    if resumed {
        let fields = report.as_object_mut().unwrap();
        fields.remove("composer_through_native");
        fields.remove("composer");
    }
    report
}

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

fn label(name: &str) -> Value {
    json!({"role": "label", "name": name})
}

fn grid(tree: &mut Value) -> &mut Vec<Value> {
    tree["children"][1]["children"].as_array_mut().unwrap()
}

fn resumed_marker() -> String {
    format!("{MARKER}_RESUMED")
}

#[test]
fn opencode_journey_receipt_requires_the_agent_field_send_echo_and_answer() {
    let agent = "@3";
    let prompt = "RUNE-IOS-OPENCODE-20261210";
    let response = format!("{OPENCODE_MARKER} {prompt}");
    let receipt = json!({
        "schema": 1, "agent": agent, "prompt": prompt, "response": response, "frames": 8,
        "input_kind": "field", "field_label": "OpenCode prompt",
        "send": "opencode-phone-send", "stop": "opencode-phone-stop",
        "stop_prompt": super::super::opencode::STOP_PROMPT,
        "question_prompt": super::super::opencode::QUESTION_PROMPT,
        "question_option": "q-opt-0", "question_label": "Cedar",
        "question_selected": true, "question_submit": "q-next",
        "question_submit_label": "Submit", "question_submit_presses": 1,
        "question_response": super::super::opencode::QUESTION_REPLY,
    });
    validate_opencode(&receipt, agent, prompt).unwrap();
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
            validate_opencode(&bad, agent, prompt).is_err(),
            "{field}={value}"
        );
    }
    assert!(validate_opencode(&without(&receipt, "response"), agent, prompt).is_err());
}

#[test]
fn ready_zero_snapshots_pass_for_both_transports_and_phases() {
    for transport in ["quic", "wss"] {
        for resumed in [false, true] {
            validate_report(&report_for(transport, resumed), transport, resumed).unwrap();
        }
    }
}

#[test]
fn report_rejects_missing_false_wrong_type_and_error() {
    let report = valid_report();
    validate_report(&report, "quic", false).unwrap();
    let bad = [
        ("connected", json!(false)),
        ("schema", json!("1")),
        ("schema", json!(true)),
        ("frames", json!(0)),
        ("frames", json!(true)),
        ("terminal_id", json!(" ")),
        ("marker_seen", json!(1)),
        ("error", json!("boom")),
        ("error", json!(true)),
        ("surface_at_scale", json!(false)),
        ("session", json!("other")),
    ];
    for (field, value) in bad {
        let report = with(&report, field, value.clone());
        assert!(
            validate_report(&report, "quic", false).is_err(),
            "{field}={value}"
        );
    }
    for field in [
        "connected",
        "frames",
        "terminal_id",
        "key_id",
        "input_contracts",
    ] {
        assert!(
            validate_report(&without(&report, field), "quic", false).is_err(),
            "{field}"
        );
    }
    for error in [Value::Null, json!(false), json!("")] {
        validate_report(&with(&report, "error", error), "quic", false).unwrap();
    }
}

#[test]
fn readiness_and_refusal_counts_are_present_and_strictly_typed() {
    #[rustfmt::skip]
    let invalid = [
        ("input_ready", vec![json!(null), json!(false), json!(0), json!(1), json!("true"), json!([]), json!({})]),
        ("input_refusals", vec![json!(null), json!(1), json!(-1), json!(false), json!(true), json!(0.0), json!("0"), json!([]), json!({})]),
    ];
    for transport in ["quic", "wss"] {
        for resumed in [false, true] {
            let report = report_for(transport, resumed);
            for (field, values) in &invalid {
                for bad in values {
                    let report = with(&report, field, bad.clone());
                    let result = validate_report(&report, transport, resumed);
                    assert!(result.is_err(), "{transport} {resumed} {field}={bad}");
                }
                assert!(validate_report(&without(&report, field), transport, resumed).is_err());
            }
        }
    }
}

#[test]
fn native_report_proves_the_requested_transport_not_just_any_connection() {
    let report = report_for("quic", false);
    assert!(validate_report(&report, "wss", false).is_err());
    for transport in [json!("quic"), json!("paired-wss"), json!(null)] {
        assert!(validate_report(&with(&report, "transport", transport), "quic", false).is_err());
    }
}

#[test]
fn initial_composer_claim_requires_completed_strict_state() {
    let invalid = [
        json!(null),
        json!([]),
        json!("empty"),
        json!({}),
        json!({"draft_empty": true}),
        json!({"pending": false}),
        json!({"draft_empty": false, "pending": false}),
        json!({"draft_empty": true, "pending": true}),
        json!({"draft_empty": 1, "pending": false}),
        json!({"draft_empty": true, "pending": 0}),
        json!({"draft_empty": "true", "pending": false}),
    ];
    for transport in ["quic", "wss"] {
        let report = report_for(transport, false);
        for bad in &invalid {
            let report = with(&report, "composer", bad.clone());
            assert!(validate_report(&report, transport, false).is_err(), "{bad}");
        }
        assert!(validate_report(&without(&report, "composer"), transport, false).is_err());
        let unclaimed = without(&report, "composer_through_native");
        assert!(validate_report(&unclaimed, transport, false).is_err());
    }
}

#[test]
fn resumed_composer_claim_requires_state_but_absence_does_not() {
    let report = report_for("quic", true);
    validate_report(&report, "quic", true).unwrap();
    let report = with(&report, "composer_through_native", json!(true));
    assert!(validate_report(&report, "quic", true).is_err());
    let done = json!({"draft_empty": true, "pending": false});
    validate_report(&with(&report, "composer", done), "quic", true).unwrap();
}

#[test]
fn import_confirmation_and_key_tag_are_required() {
    let report = valid_report();
    for field in ["onboarding_import", "onboarding_confirmed"] {
        assert!(validate_report(&with(&report, field, json!(false)), "quic", false).is_err());
        assert!(validate_report(&without(&report, field), "quic", false).is_err());
    }
    let resumed = report_for("quic", true);
    for field in ["onboarding_import", "onboarding_confirmed"] {
        assert!(validate_report(&with(&resumed, field, json!(true)), "quic", true).is_err());
    }
    assert!(
        validate_report(
            &with(&report, "resumed_identity", json!(true)),
            "quic",
            false
        )
        .is_err()
    );
    for key in [
        json!(""),
        json!("not-a-uuid"),
        json!(7),
        json!(null),
        json!("11111111111141118111111111111111"),
    ] {
        assert!(
            validate_report(&with(&report, "key_id", key.clone()), "quic", false).is_err(),
            "{key}"
        );
    }
}

#[test]
fn every_named_contract_group_is_present_once() {
    validate_input_contracts(Some(&json!(INPUT_CONTRACTS))).unwrap();
    assert!(validate_input_contracts(None).is_err());
    for (index, _) in INPUT_CONTRACTS.iter().enumerate() {
        let mut missing = INPUT_CONTRACTS.to_vec();
        missing.remove(index);
        assert!(validate_input_contracts(Some(&json!(missing))).is_err());
    }
    let mut repeated = INPUT_CONTRACTS.to_vec();
    repeated.push(INPUT_CONTRACTS[0]);
    assert!(validate_input_contracts(Some(&json!(repeated))).is_err());
    let mut typed = json!(INPUT_CONTRACTS);
    typed.as_array_mut().unwrap().push(json!(1));
    assert!(validate_input_contracts(Some(&typed)).is_err());
    assert!(validate_input_contracts(Some(&json!("field-editing"))).is_err());
}

#[test]
fn native_report_requires_the_control_stability_contract() {
    for contract in ["native-control-stability", "native-control-teardown"] {
        let kept: Vec<_> = INPUT_CONTRACTS.iter().filter(|c| **c != contract).collect();
        let report = with(&valid_report(), "input_contracts", json!(kept));
        assert!(
            validate_report(&report, "quic", false).is_err(),
            "{contract}"
        );
    }
}

#[test]
fn valid_initial_and_resumed_pairs() {
    for marker in [MARKER.to_owned(), resumed_marker()] {
        let (tree, report) = paired_evidence(&marker);
        validate_tree(&tree, &report, &marker).unwrap();
    }
}

#[test]
fn phase_marker_requires_closed_witness_boundaries() {
    let (mut tree, report) = paired_evidence(MARKER);
    for text in [
        MARKER.to_owned(),
        format!("[{MARKER}]"),
        format!("[[{MARKER}"),
        format!("{MARKER}]]"),
    ] {
        grid(&mut tree)[0] = label(&text);
        assert!(validate_tree(&tree, &report, MARKER).is_err(), "{text}");
    }
}

#[test]
fn wrapped_wrong_phase_and_stale_markers_cannot_satisfy_current_phase() {
    let resumed = resumed_marker();
    let (mut tree, report) = paired_evidence(&resumed);
    grid(&mut tree)[0] = label(&format!("[[{MARKER}]]"));
    assert!(validate_tree(&tree, &report, &resumed).is_err());
    let (initial_tree, initial) = paired_evidence(MARKER);
    assert!(validate_tree(&initial_tree, &initial, &resumed).is_err());
    let (mut stale, report) = paired_evidence(MARKER);
    stale["qualification"]["marker"] = json!(resumed);
    assert!(validate_tree(&stale, &report, &resumed).is_err());
}

#[test]
fn empty_marker_cannot_supply_an_empty_witness() {
    let (mut tree, report) = paired_evidence(MARKER);
    tree["qualification"]["marker"] = json!("");
    grid(&mut tree).push(label("[[]]"));
    assert!(validate_tree(&tree, &report, "").is_err());
}

#[test]
fn metadata_and_other_grid_cannot_supply_selected_grid_marker() {
    let (mut tree, report) = paired_evidence(MARKER);
    grid(&mut tree)[0] = label("nothing here");
    let other = json!({"role": "generic", "key": "grid-other", "children": [label(&format!("[[{MARKER}]]"))]});
    tree["children"].as_array_mut().unwrap().push(other);
    tree["qualification"]["witness"] = json!(format!("[[{MARKER}]]"));
    assert!(validate_tree(&tree, &report, MARKER).is_err());
}

#[test]
fn grid_root_name_and_non_label_descendants_are_not_terminal_text() {
    for role in ["generic", "button", "text-input"] {
        let (mut tree, report) = paired_evidence(MARKER);
        tree["children"][1]["name"] = json!(format!("[[{MARKER}]]"));
        grid(&mut tree)[0] = json!({"role": role, "name": format!("[[{MARKER}]]")});
        assert!(validate_tree(&tree, &report, MARKER).is_err(), "{role}");
    }
}

#[test]
fn a_terminal_grid_uses_its_read_only_screen_value() {
    let (mut tree, report) = paired_evidence(MARKER);
    let terminal = tree["children"][1]["key"].clone();
    tree["children"][1] = json!({
        "role": "terminal", "key": terminal, "name": "Terminal",
        "value": format!("[[{MARKER}]]\n[[{COMPOSER_MARKER}]]"),
    });
    validate_tree(&tree, &report, MARKER).unwrap();

    tree["children"][1]["role"] = json!("group");
    assert!(validate_tree(&tree, &report, MARKER).is_err());
}

#[test]
fn qualification_metadata_is_strictly_typed_and_report_bound() {
    let (tree, report) = paired_evidence(MARKER);
    let bad = [
        ("schema", json!(2)),
        ("schema", json!("1")),
        ("marker", json!(null)),
        ("frames", json!(4)),
        ("frames", json!("3")),
        ("terminal_id", json!(123)),
        ("terminal_id", json!("other")),
    ];
    for (field, value) in bad {
        let mut tree = tree.clone();
        tree["qualification"][field] = value.clone();
        assert!(
            validate_tree(&tree, &report, MARKER).is_err(),
            "{field}={value}"
        );
    }
    for field in ["schema", "marker", "frames", "terminal_id"] {
        let mut tree = tree.clone();
        tree["qualification"].as_object_mut().unwrap().remove(field);
        assert!(validate_tree(&tree, &report, MARKER).is_err(), "{field}");
    }
    let mut tree = tree;
    tree["qualification"] = json!([]);
    assert!(validate_tree(&tree, &report, MARKER).is_err());
}

#[test]
fn report_tree_readiness_is_strict_and_frame_bound() {
    let (tree, report) = paired_evidence(MARKER);
    let bad = [
        ("tree_marker_seen", json!(false)),
        ("tree_marker_seen", json!(1)),
        ("tree_frames", json!(2)),
        ("tree_frames", json!("3")),
        ("frames", json!(0)),
        ("terminal_id", json!("")),
    ];
    for (field, value) in bad {
        let report = with(&report, field, value.clone());
        assert!(
            validate_tree(&tree, &report, MARKER).is_err(),
            "{field}={value}"
        );
    }
}

#[test]
fn wrong_missing_or_duplicate_selected_grids_are_not_ready() {
    let (mut tree, report) = paired_evidence(MARKER);
    tree["children"][1]["key"] = json!("grid-999");
    assert!(validate_tree(&tree, &report, MARKER).is_err());
    let (mut tree, report) = paired_evidence(MARKER);
    tree["children"][1].as_object_mut().unwrap().remove("key");
    assert!(validate_tree(&tree, &report, MARKER).is_err());
    let (mut tree, report) = paired_evidence(MARKER);
    let duplicate = tree["children"][1].clone();
    tree["children"].as_array_mut().unwrap().push(duplicate);
    assert!(validate_tree(&tree, &report, MARKER).is_err());
}

#[test]
fn truncated_or_malformed_tree_is_rejected() {
    let (tree, report) = paired_evidence(MARKER);
    for broken in [
        json!(null),
        json!([]),
        json!({"children": []}),
        json!({"role": 1}),
    ] {
        assert!(validate_tree(&broken, &report, MARKER).is_err(), "{broken}");
    }
    let mut children = tree.clone();
    children["children"] = json!({"role": "label"});
    assert!(validate_tree(&children, &report, MARKER).is_err());
    let mut node = tree;
    grid(&mut node).push(json!("label"));
    assert!(validate_tree(&node, &report, MARKER).is_err());
}

#[test]
fn session_must_be_named_in_the_accessibility_tree() {
    let (mut tree, report) = paired_evidence(MARKER);
    tree["children"][0]["name"] = json!("other session");
    assert!(validate_tree(&tree, &report, MARKER).is_err());
    // Metadata is not walked: naming the session there is not enough.
    tree["qualification"]["session"] = json!(SESSION);
    assert!(validate_tree(&tree, &report, MARKER).is_err());
}

#[test]
fn marker_can_wrap_over_multiple_rows_or_styled_runs() {
    for marker in [MARKER.to_owned(), resumed_marker()] {
        let (mut tree, report) = paired_evidence(&marker);
        let witness = format!("[[{marker}]]");
        let composer = (marker == MARKER).then(|| label(COMPOSER));
        for split in 1..witness.len() {
            let (head, tail) = witness.split_at(split);
            let runs = |children: Vec<Value>| json!({"role": "generic", "children": children});
            *grid(&mut tree) = vec![runs(vec![label(head)]), runs(vec![label(tail)])];
            grid(&mut tree).extend(composer.clone());
            validate_tree(&tree, &report, &marker).unwrap();
            *grid(&mut tree) = vec![label(&format!("{head}\n{tail}"))];
            grid(&mut tree).extend(composer.clone());
            validate_tree(&tree, &report, &marker).unwrap();
        }
    }
}

#[test]
fn exact_marker_on_a_separate_row_is_not_hidden_by_flattening() {
    let (mut tree, report) = paired_evidence(MARKER);
    let witness = format!("[[{MARKER}]]");
    *grid(&mut tree) = vec![
        label("prefix"),
        label(&witness),
        label("suffix"),
        label(COMPOSER),
    ];
    validate_tree(&tree, &report, MARKER).unwrap();
}

#[test]
fn composer_claim_requires_closed_output_in_the_selected_grid() {
    let echo = r"printf '\133\133RUNE_IOS_COMPOSER_OK\135\135'";
    #[rustfmt::skip]
    let texts = ["", "RUNE_IOS_COMPOSER_OK", "[RUNE_IOS_COMPOSER_OK]", "[[RUNE_IOS_COMPOSER_OK",
        "[[RUNE_IOS_COMPOSER_OK_OLD]]", echo];
    for text in texts {
        let (mut tree, report) = paired_evidence(MARKER);
        grid(&mut tree)[1]["name"] = json!(text);
        let other = json!({"role": "group", "key": "grid-other", "children": [label(COMPOSER)]});
        tree["children"].as_array_mut().unwrap().push(other);
        tree["qualification"]["composer"] = json!(COMPOSER);
        assert!(validate_tree(&tree, &report, MARKER).is_err(), "{text}");
    }
}

#[test]
fn composer_output_can_wrap_within_the_same_selected_grid() {
    for split in 1..COMPOSER.len() {
        let (head, tail) = COMPOSER.split_at(split);
        let (mut tree, report) = paired_evidence(MARKER);
        grid(&mut tree).truncate(1);
        grid(&mut tree).extend([label(head), label(tail)]);
        validate_tree(&tree, &report, MARKER).unwrap();
        grid(&mut tree).truncate(1);
        grid(&mut tree).push(label(&format!("{head}\n{tail}")));
        validate_tree(&tree, &report, MARKER).unwrap();
    }
}

#[test]
fn composer_root_names_and_non_label_nodes_cannot_supply_output() {
    for role in ["generic", "button", "text-input"] {
        let (mut tree, report) = paired_evidence(MARKER);
        tree["children"][1]["name"] = json!(COMPOSER);
        grid(&mut tree)[1] = json!({"role": role, "name": COMPOSER});
        assert!(validate_tree(&tree, &report, MARKER).is_err(), "{role}");
    }
}

#[test]
fn resumed_composer_claim_also_requires_its_selected_grid_output() {
    let marker = resumed_marker();
    let (mut tree, report) = paired_evidence(&marker);
    validate_tree(&tree, &report, &marker).unwrap();
    let report = with(&report, "composer_through_native", json!(true));
    assert!(validate_tree(&tree, &report, &marker).is_err());
    grid(&mut tree).push(label(COMPOSER));
    validate_tree(&tree, &report, &marker).unwrap();
}
